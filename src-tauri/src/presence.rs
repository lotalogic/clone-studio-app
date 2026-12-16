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

//! The spectra the assistant's presence follows (api.ts, "assistant:
//! presence spectra"): microphone frames while it listens, and one speech
//! track per audio it plays. The analysis is cs-audio's; this file holds the
//! events, their DTOs, and the base64 framing.

use base64::Engine as _;
use cs_audio::{Clip, SPECTRUM_BANDS, SPEECH_TRACK_HOP_MS, SpectrumFrame, speech_track};
use serde::Serialize;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Instant, SystemTime, UNIX_EPOCH};
use tauri::AppHandle;

use crate::commands::emit;

pub const EV_MIC_SPECTRUM: &str = "assistant://mic-spectrum";
pub const EV_SPEECH_TRACK: &str = "assistant://speech-track";
pub const EV_SPEECH_TRACK_ENDED: &str = "assistant://speech-track-ended";

/// `MicSpectrumFrame` in api.ts.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MicSpectrumDto {
    /// The push-to-talk turn; null in hands-free (no turn exists until an
    /// utterance has been heard).
    pub turn_id: Option<String>,
    pub bands: [u8; SPECTRUM_BANDS],
    pub rms_db: f32,
}

/// `SpeechTrack` in api.ts.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SpeechTrackDto {
    pub turn_id: String,
    pub utterance_id: String,
    pub started_at: u64,
    pub hop_ms: u32,
    pub duration_secs: f64,
    pub frame_count: usize,
    pub frames: String,
}

/// `SpeechTrackEnded.reason` in api.ts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum TrackEnd {
    Finished,
    Stopped,
}

/// `SpeechTrackEnded` in api.ts.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SpeechTrackEndedDto {
    pub turn_id: String,
    pub utterance_id: String,
    pub reason: TrackEnd,
}

pub fn mic_frame(turn_id: Option<String>, f: SpectrumFrame) -> MicSpectrumDto {
    MicSpectrumDto {
        turn_id,
        bands: f.bands,
        rms_db: f.rms_db,
    }
}

/// Emits each microphone frame as `assistant://mic-spectrum`.
pub fn mic_emitter(
    app: &AppHandle,
    turn_id: Option<String>,
) -> impl FnMut(SpectrumFrame) + Send + 'static {
    let app = app.clone();
    move |f| {
        crate::stage::mic_frame(&app, &f);
        emit(&app, EV_MIC_SPECTRUM, mic_frame(turn_id.clone(), f))
    }
}

/// A system-clock reading of `at` (an `Instant`, maybe in the future), in
/// Unix ms: what `Date.now()` in the webview will read then.
pub fn unix_ms_at(at: Instant) -> u64 {
    let now_ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i128)
        .unwrap_or(0);
    let now = Instant::now();
    let delta = if at >= now {
        at.duration_since(now).as_millis() as i128
    } else {
        -(now.duration_since(at).as_millis() as i128)
    };
    (now_ms + delta).max(0) as u64
}

static NEXT_UTTERANCE: AtomicU64 = AtomicU64::new(1);

/// One audio's track, analysed before playing, waiting for its start.
pub struct PreparedTrack {
    turn_id: String,
    utterance_id: String,
    hop_ms: u32,
    duration_secs: f64,
    frame_count: usize,
    frames: String,
    /// The same frames, raw, for the stage's `audio` messages.
    raw: Arc<Vec<u8>>,
    started: Arc<AtomicBool>,
}

/// Analyses `clip` (mono) for turn `turn_id`. DSP: call it off the async
/// core threads. `None` if the clip cannot be analysed (logged).
pub fn prepare(clip: &Clip, turn_id: String) -> Option<PreparedTrack> {
    match speech_track(&clip.samples, clip.sample_rate, SPEECH_TRACK_HOP_MS) {
        Ok(t) => Some(PreparedTrack {
            turn_id,
            utterance_id: format!("u{}", NEXT_UTTERANCE.fetch_add(1, Ordering::Relaxed)),
            hop_ms: t.hop_ms,
            duration_secs: t.duration_secs,
            frame_count: t.frame_count,
            frames: base64::engine::general_purpose::STANDARD.encode(&t.frames),
            raw: Arc::new(t.frames),
            started: Arc::new(AtomicBool::new(false)),
        }),
        Err(e) => {
            log::warn!("presence: the speech track could not be computed: {e}");
            None
        }
    }
}

impl PreparedTrack {
    fn dto(&self, started_at: u64) -> SpeechTrackDto {
        SpeechTrackDto {
            turn_id: self.turn_id.clone(),
            utterance_id: self.utterance_id.clone(),
            started_at,
            hop_ms: self.hop_ms,
            duration_secs: self.duration_secs,
            frame_count: self.frame_count,
            frames: self.frames.clone(),
        }
    }

    /// The two callbacks of `AudioEngine::play_tracked`'s ends: the track
    /// is sent when the sound starts, its end only if it was sent.
    pub fn callbacks(
        self,
        app: &AppHandle,
    ) -> (
        impl FnOnce(Instant) + Send + 'static,
        impl FnOnce(cs_audio::PlaybackEnd) + Send + 'static,
    ) {
        let ended = SpeechTrackEndedDto {
            turn_id: self.turn_id.clone(),
            utterance_id: self.utterance_id.clone(),
            reason: TrackEnd::Finished,
        };
        let started = self.started.clone();
        let (a1, a2) = (app.clone(), app.clone());
        let stop = tokio_util::sync::CancellationToken::new();
        let stop_stage = stop.clone();
        let on_start = move |at: Instant| {
            self.started.store(true, Ordering::SeqCst);
            crate::stage::stream_speech(&a1, self.raw.clone(), self.hop_ms, at, stop_stage);
            emit(&a1, EV_SPEECH_TRACK, self.dto(unix_ms_at(at)));
        };
        let on_end = move |end: cs_audio::PlaybackEnd| {
            stop.cancel();
            if started.load(Ordering::SeqCst) {
                let reason = match end {
                    cs_audio::PlaybackEnd::Finished => TrackEnd::Finished,
                    _ => TrackEnd::Stopped,
                };
                emit(
                    &a2,
                    EV_SPEECH_TRACK_ENDED,
                    SpeechTrackEndedDto { reason, ..ended },
                );
            }
        };
        (on_start, on_end)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cs_audio::SPEECH_TRACK_STRIDE;

    #[test]
    fn dto_shapes_match_api_ts() {
        let f = SpectrumFrame {
            bands: std::array::from_fn(|i| i as u8),
            rms_db: -12.5,
        };
        let v = serde_json::to_value(mic_frame(None, f)).unwrap();
        assert_eq!(v["turnId"], serde_json::Value::Null);
        assert_eq!(v["bands"].as_array().unwrap().len(), 24);
        assert_eq!(v["bands"][23], 23);
        assert_eq!(v["rmsDb"], -12.5);
        let v = serde_json::to_value(mic_frame(Some("t1".into()), f)).unwrap();
        assert_eq!(v["turnId"], "t1");

        let clip = Clip::new(vec![0.1; 2400], 24_000);
        let t = prepare(&clip, "t2".into()).unwrap();
        let v = serde_json::to_value(t.dto(1234)).unwrap();
        let keys: Vec<_> = v.as_object().unwrap().keys().cloned().collect();
        let mut want = [
            "turnId",
            "utteranceId",
            "startedAt",
            "hopMs",
            "durationSecs",
            "frameCount",
            "frames",
        ];
        want.sort();
        let mut keys = keys;
        keys.sort();
        assert_eq!(keys, want);
        assert_eq!(v["hopMs"], 20);
        assert_eq!(v["frameCount"], 5);
        let bytes = base64::engine::general_purpose::STANDARD
            .decode(v["frames"].as_str().unwrap())
            .unwrap();
        assert_eq!(bytes.len(), 5 * SPEECH_TRACK_STRIDE);
        assert_eq!(
            serde_json::to_value(SpeechTrackEndedDto {
                turn_id: "t".into(),
                utterance_id: "u".into(),
                reason: TrackEnd::Stopped
            })
            .unwrap(),
            serde_json::json!({"turnId": "t", "utteranceId": "u", "reason": "stopped"})
        );
        assert_eq!(EV_MIC_SPECTRUM, "assistant://mic-spectrum");
        assert_eq!(EV_SPEECH_TRACK, "assistant://speech-track");
        assert_eq!(EV_SPEECH_TRACK_ENDED, "assistant://speech-track-ended");
    }

    #[test]
    fn instants_become_unix_ms() {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_millis() as u64;
        let later = unix_ms_at(Instant::now() + std::time::Duration::from_millis(500));
        assert!(
            (later as i64 - now as i64 - 500).abs() < 50,
            "{later} {now}"
        );
        let earlier = unix_ms_at(Instant::now() - std::time::Duration::from_millis(500));
        assert!((now as i64 - earlier as i64 - 500).abs() < 50);
    }

    /// The speech track's encoding, locked by a fixture (the stage streams
    /// these frames; the React presence that decoded the whole track in
    /// the webview is gone): a 100 ms, 24 kHz clip, a 1 kHz tone of RMS -12 dBFS (peak 0.3548)
    /// for 60 ms, then silence. Regenerate with
    /// `CS_WRITE_FIXTURE=1 cargo test -p clone-studio speech_track_fixture`.
    #[test]
    fn speech_track_fixture() {
        let rate = 24_000u32;
        let samples: Vec<f32> = (0..2400)
            .map(|i| {
                if i < 1440 {
                    0.3548 * (std::f32::consts::TAU * 1000.0 * i as f32 / rate as f32).sin()
                } else {
                    0.0
                }
            })
            .collect();
        let t = prepare(&Clip::new(samples, rate), "t-fixture".into()).unwrap();
        let dto = t.dto(1_700_000_000_000);
        let raw = base64::engine::general_purpose::STANDARD
            .decode(&dto.frames)
            .unwrap();
        let fixture = serde_json::json!({
            "track": dto,
            "bytes": raw,
        });
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/speech_track.fixture.json");
        let text = serde_json::to_string(&fixture).unwrap() + "\n";
        if std::env::var_os("CS_WRITE_FIXTURE").is_some() {
            std::fs::write(&path, &text).unwrap();
        }
        let saved = std::fs::read_to_string(&path).unwrap_or_default();
        let saved: serde_json::Value = serde_json::from_str(&saved)
            .expect("fixture missing or unreadable: run with CS_WRITE_FIXTURE=1 once");
        // Same bytes as committed.
        assert_eq!(saved["bytes"], fixture["bytes"]);
        assert_eq!(saved["track"]["frames"], fixture["track"]["frames"]);
        assert_eq!(dto.frame_count, 5);
        // Frame 0 holds the tone: loud envelope, 1 kHz band highest.
        assert!(raw[0] > 200, "{}", raw[0]);
        let bands = &raw[1..SPEECH_TRACK_STRIDE];
        let top = bands.iter().enumerate().max_by_key(|(_, v)| **v).unwrap().0;
        let e = cs_audio::band_edges();
        assert!(e[top] <= 1000.0 && 1000.0 < e[top + 1]);
        // The last frame is silence.
        assert!(raw[4 * SPEECH_TRACK_STRIDE..].iter().all(|&b| b == 0));
    }
}
