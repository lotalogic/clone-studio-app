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

//! Monotonic timings for recent TTS requests in this app session. No text or audio.
use rmcp::schemars::{self, JsonSchema};
use serde::Serialize;
use std::{
    collections::VecDeque,
    path::{Path, PathBuf},
    sync::Mutex,
    time::Instant,
};

#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct Measurement {
    pub voice_model: String,
    /// assistant_sentence, generated_clip, or voice_preview.
    pub source: String,
    /// Time from sending the request to having the audio file ready.
    pub synthesis_ms: u64,
    /// Time from sending the request to the device's first output frame.
    /// None until playback starts. Includes any wait for playback.
    pub model_to_output_ms: Option<u64>,
    /// Delay from finished synthesis to requesting playback (manual playback or queued speech).
    pub wait_for_play_ms: Option<u64>,
}

#[derive(Default, Debug, Serialize, JsonSchema)]
pub struct SpeechLatency {
    pub last_generated: Option<Measurement>,
    pub last_played: Option<Measurement>,
}

impl SpeechLatency {
    pub fn spoken(&self, lang: cs_lang::Lang) -> String {
        use cs_lang::tr;
        let Some(m) = &self.last_generated else {
            return tr!(lang, speech_latency::NONE);
        };
        let mut answer = String::new();
        if m.model_to_output_ms.is_none() {
            answer = tr!(
                lang,
                speech_latency::GENERATED,
                model = m.voice_model,
                ms = m.synthesis_ms
            );
        }
        if let Some(p) = &self.last_played
            && let Some(ms) = p.model_to_output_ms
        {
            let wait = p.wait_for_play_ms.unwrap_or_default();
            answer += &tr!(
                lang,
                speech_latency::PLAYED,
                model = p.voice_model,
                ms = ms,
                wait = wait
            );
        }
        answer.trim().to_owned()
    }
}

struct Sample {
    path: PathBuf,
    sent: Instant,
    ready: Instant,
    measurement: Measurement,
}

#[derive(Default)]
struct History {
    recent: VecDeque<Sample>,
    played: Option<(Instant, Measurement)>,
}

#[derive(Default)]
pub struct SpeechTimings(Mutex<History>);

impl SpeechTimings {
    pub fn generated(&self, path: &Path, info: &cs_engine::GenerateInfo, source: &str) {
        if let Some(sent) = info.dispatched_at {
            self.record(
                path,
                sent,
                Instant::now(),
                info.model.display_name(),
                source,
            );
        }
    }

    fn record(&self, path: &Path, sent: Instant, ready: Instant, model: &str, source: &str) {
        let mut h = self.0.lock().unwrap_or_else(|e| e.into_inner());
        if h.recent.len() >= 128 {
            h.recent.pop_front();
        }
        h.recent.push_back(Sample {
            path: path.into(),
            sent,
            ready,
            measurement: Measurement {
                voice_model: model.into(),
                source: source.into(),
                synthesis_ms: millis(sent, ready),
                model_to_output_ms: None,
                wait_for_play_ms: None,
            },
        });
    }

    /// First play only: replaying a saved file must not inflate the measurement.
    pub fn playing(&self, path: &Path, requested: Instant, output: Instant) {
        let mut h = self.0.lock().unwrap_or_else(|e| e.into_inner());
        let Some(sample) = h
            .recent
            .iter_mut()
            .rev()
            .find(|s| s.path == path && s.ready <= requested)
        else {
            return;
        };
        if sample.measurement.model_to_output_ms.is_some() || output < requested {
            return;
        }
        sample.measurement.model_to_output_ms = Some(millis(sample.sent, output));
        sample.measurement.wait_for_play_ms = Some(millis(sample.ready, requested));
        let m = sample.measurement.clone();
        if h.played.as_ref().is_none_or(|(at, _)| *at <= output) {
            h.played = Some((output, m));
        }
    }

    pub fn report(&self) -> SpeechLatency {
        let h = self.0.lock().unwrap_or_else(|e| e.into_inner());
        SpeechLatency {
            last_generated: h.recent.back().map(|s| s.measurement.clone()),
            last_played: h.played.as_ref().map(|(_, m)| m.clone()),
        }
    }
}

fn millis(start: Instant, end: Instant) -> u64 {
    end.saturating_duration_since(start).as_millis() as u64
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;
    #[test]
    fn buffered_sentences_and_replays_keep_their_own_first_device_time() {
        let h = SpeechTimings::default();
        let t = Instant::now();
        let at = |ms| t + Duration::from_millis(ms);
        let a = Path::new("a");
        let b = Path::new("b");
        h.record(a, t, at(50), "A", "assistant_sentence");
        h.record(b, at(51), at(90), "B", "generated_clip");
        h.playing(a, at(100), at(125));
        h.playing(a, at(300), at(333));
        let r = h.report();
        assert_eq!(r.last_generated.unwrap().model_to_output_ms, None);
        let played = r.last_played.unwrap();
        assert_eq!(played.model_to_output_ms, Some(125));
        assert_eq!(played.wait_for_play_ms, Some(50));
        h.playing(b, at(500), at(510));
        assert_eq!(
            h.report().last_played.unwrap().model_to_output_ms,
            Some(459)
        );
    }
}
