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

//! Where the seconds of one assistant turn go: marks taken along the turn,
//! relative to one origin (the end of the user's speech for a voice turn,
//! the start of the turn otherwise), summed up in one log line and in the
//! turn record (`AssistantTimeline` in api.ts).
//!
//! Only names, durations and counts: never the user's words, the answer or
//! a tool's arguments.
//!
//! The host owns the [`TurnTimeline`] and marks most of it (transcription,
//! first token, tools, speech); the agent loop and the CLI runner mark the
//! requests they send through [`scope`] / [`mark`], a task-local, so that
//! no signature changes for a measurement.

use serde::Serialize;
use std::sync::{Arc, Mutex};
use std::time::Instant;

#[derive(Debug, Clone)]
struct ToolMark {
    call_id: String,
    name: String,
    started: Instant,
    ended: Option<Instant>,
}

#[derive(Debug)]
struct Marks {
    origin: Instant,
    brain: Option<String>,
    brain_provider: Option<String>,
    brain_model: Option<String>,
    brain_effort: Option<String>,
    voice_model: Option<String>,
    cli: bool,
    stt: Option<Instant>,
    sent: Option<Instant>,
    request: Option<Instant>,
    first_token: Option<Instant>,
    tools: Vec<ToolMark>,
    first_sentence: Option<Instant>,
    first_audio: Option<Instant>,
    first_tts_secs: Option<f64>,
    end: Option<Instant>,
    requests: u32,
}

/// The marks of one turn. Cheap to clone (shared); every mark after the
/// first of its kind is ignored, except tools and requests, which add up.
#[derive(Debug, Clone)]
pub struct TurnTimeline(Arc<Mutex<Marks>>);

/// One tool call: its name, when it started and how long it took (`None`
/// when it never finished: the turn was cut).
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolTiming {
    pub name: String,
    pub at_secs: f64,
    pub secs: Option<f64>,
}

/// `AssistantTimeline` in api.ts: seconds from the origin, `None` when the
/// mark was not reached.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TimelineSummary {
    /// "provider/model effort x" (no secrets: names only).
    pub brain: Option<String>,
    #[serde(skip)]
    pub brain_provider: Option<String>,
    #[serde(skip)]
    pub brain_model: Option<String>,
    #[serde(skip)]
    pub brain_effort: Option<String>,
    /// The voice's speech model, when the answer was to be spoken.
    pub voice_model: Option<String>,
    /// The brain is a command-line agent: `request_secs` is its spawn.
    pub cli: bool,
    pub stt_secs: Option<f64>,
    /// The request handed to the brain (after the continuation's hold).
    pub sent_secs: Option<f64>,
    /// The first model request sent, or the CLI process spawned.
    pub request_secs: Option<f64>,
    pub first_token_secs: Option<f64>,
    pub tools: Vec<ToolTiming>,
    /// The first sentence given to speech synthesis.
    pub first_sentence_secs: Option<f64>,
    /// Its first sample at the output device.
    pub first_audio_secs: Option<f64>,
    /// That sentence's generation time.
    pub first_tts_secs: Option<f64>,
    /// The end of the turn, speech included.
    pub end_secs: Option<f64>,
    /// Model requests (CLI: processes run).
    pub requests: u32,
}

impl TurnTimeline {
    pub fn new(origin: Instant) -> Self {
        Self(Arc::new(Mutex::new(Marks {
            origin,
            brain: None,
            brain_provider: None,
            brain_model: None,
            brain_effort: None,
            voice_model: None,
            cli: false,
            stt: None,
            sent: None,
            request: None,
            first_token: None,
            tools: Vec::new(),
            first_sentence: None,
            first_audio: None,
            first_tts_secs: None,
            end: None,
            requests: 0,
        })))
    }

    fn with<R>(&self, f: impl FnOnce(&mut Marks) -> R) -> R {
        f(&mut self.0.lock().unwrap_or_else(|e| e.into_inner()))
    }

    /// Moves the origin (a voice turn learns when the speech ended).
    pub fn set_origin(&self, origin: Instant) {
        self.with(|m| m.origin = origin);
    }

    pub fn set_brain(&self, brain: String, cli: bool) {
        self.with(|m| {
            m.brain = Some(brain);
            m.cli = cli;
        });
    }

    /// Records structured provider/model/effort alongside the formatted
    /// `brain` label used by `format_line` and `api.ts`.
    pub fn set_brain_parts(&self, provider: &str, model: &str, effort: Option<&str>, cli: bool) {
        self.with(|m| {
            m.brain = Some(format!(
                "{provider}/{model} effort {}",
                effort.unwrap_or("-")
            ));
            m.brain_provider = Some(provider.to_string());
            m.brain_model = (!model.is_empty()).then(|| model.to_string());
            m.brain_effort = effort.map(str::to_string);
            m.cli = cli;
        });
    }

    pub fn set_voice_model(&self, model: Option<String>) {
        self.with(|m| m.voice_model = model);
    }

    pub fn transcribed(&self, at: Instant) {
        self.with(|m| {
            m.stt.get_or_insert(at);
        });
    }

    pub fn sent(&self, at: Instant) {
        self.with(|m| {
            m.sent.get_or_insert(at);
        });
    }

    /// A model request sent, or a CLI process spawned.
    pub fn request(&self, at: Instant) {
        self.with(|m| {
            m.request.get_or_insert(at);
            m.requests += 1;
        });
    }

    pub fn first_token(&self, at: Instant) {
        self.with(|m| {
            m.first_token.get_or_insert(at);
        });
    }

    pub fn tool_started(&self, call_id: &str, name: &str, at: Instant) {
        self.with(|m| {
            m.tools.push(ToolMark {
                call_id: call_id.to_string(),
                name: name.to_string(),
                started: at,
                ended: None,
            })
        });
    }

    pub fn tool_finished(&self, call_id: &str, at: Instant) {
        self.with(|m| {
            if let Some(t) = m
                .tools
                .iter_mut()
                .rev()
                .find(|t| t.call_id == call_id && t.ended.is_none())
            {
                t.ended = Some(at);
            }
        });
    }

    pub fn sentence(&self, at: Instant) {
        self.with(|m| {
            m.first_sentence.get_or_insert(at);
        });
    }

    /// A sentence's first sample reached the output; `tts_secs` is its
    /// generation time. Only the first counts.
    pub fn audio(&self, at: Instant, tts_secs: f64) {
        self.with(|m| {
            if m.first_audio.is_none() {
                m.first_audio = Some(at);
                m.first_tts_secs = Some(tts_secs);
            }
        });
    }

    pub fn end(&self, at: Instant) {
        self.with(|m| {
            m.end.get_or_insert(at);
        });
    }

    pub fn summary(&self) -> TimelineSummary {
        self.with(|m| {
            let rel = |t: Option<Instant>| {
                t.map(|t| {
                    if t >= m.origin {
                        t.duration_since(m.origin).as_secs_f64()
                    } else {
                        -m.origin.duration_since(t).as_secs_f64()
                    }
                })
            };
            TimelineSummary {
                brain: m.brain.clone(),
                brain_provider: m.brain_provider.clone(),
                brain_model: m.brain_model.clone(),
                brain_effort: m.brain_effort.clone(),
                voice_model: m.voice_model.clone(),
                cli: m.cli,
                stt_secs: rel(m.stt),
                sent_secs: rel(m.sent),
                request_secs: rel(m.request),
                first_token_secs: rel(m.first_token),
                tools: m
                    .tools
                    .iter()
                    .map(|t| ToolTiming {
                        name: t.name.clone(),
                        at_secs: rel(Some(t.started)).unwrap_or_default(),
                        secs: t
                            .ended
                            .map(|e| e.saturating_duration_since(t.started).as_secs_f64()),
                    })
                    .collect(),
                first_sentence_secs: rel(m.first_sentence),
                first_audio_secs: rel(m.first_audio),
                first_tts_secs: m.first_tts_secs,
                end_secs: rel(m.end),
                requests: m.requests,
            }
        })
    }
}

fn secs(v: Option<f64>) -> String {
    v.map_or_else(|| "-".to_string(), |s| format!("{s:.2}s"))
}

impl TimelineSummary {
    /// The log line. `outcome`: "complete", "cancelled", "interrupted"...
    pub fn format_line(&self, outcome: &str) -> String {
        let tools: Vec<String> = self
            .tools
            .iter()
            .map(|t| format!("{} {} at {:.2}s", t.name, secs(t.secs), t.at_secs))
            .collect();
        format!(
            "turn timing ({outcome}): brain {}, voice {}; stt {}, sent {}, {} {}, first token {}, tools [{}], first sentence {}, first audio {} (tts {}), end {}; requests {}, tools {}",
            self.brain.as_deref().unwrap_or("-"),
            self.voice_model.as_deref().unwrap_or("-"),
            secs(self.stt_secs),
            secs(self.sent_secs),
            if self.cli { "spawn" } else { "request" },
            secs(self.request_secs),
            secs(self.first_token_secs),
            tools.join(", "),
            secs(self.first_sentence_secs),
            secs(self.first_audio_secs),
            secs(self.first_tts_secs),
            secs(self.end_secs),
            self.requests,
            self.tools.len(),
        )
    }
}

tokio::task_local! {
    static CURRENT: TurnTimeline;
}

/// Runs `fut` with `timeline` reachable through [`mark`].
pub async fn scope<F: std::future::Future>(timeline: TurnTimeline, fut: F) -> F::Output {
    CURRENT.scope(timeline, fut).await
}

/// Marks the timeline of the turn this task runs, if any.
pub fn mark(f: impl FnOnce(&TurnTimeline)) {
    let _ = CURRENT.try_with(|t| f(t));
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn marks_are_relative_to_the_origin_and_missing_ones_print_a_dash() {
        let t0 = Instant::now();
        let at = |ms: u64| t0 + Duration::from_millis(ms);
        let tl = TurnTimeline::new(at(100));
        tl.set_brain("codex-cli/gpt-5-mini effort low".into(), true);
        tl.set_voice_model(Some("zonos3-mini".into()));
        tl.transcribed(at(520));
        tl.sent(at(1150));
        tl.sent(at(2000)); // only the first counts
        tl.request(at(1500));
        tl.first_token(at(3200));
        tl.tool_started("c1", "speak", at(3300));
        tl.tool_finished("c1", at(4100));
        tl.tool_started("c2", "list_voices", at(4200));
        tl.request(at(4300));
        tl.sentence(at(3700));
        tl.audio(at(4400), 0.65);
        tl.audio(at(5000), 0.3);
        tl.end(at(8000));
        let s = tl.summary();
        assert_eq!(s.requests, 2);
        assert_eq!(s.tools.len(), 2);
        assert_eq!(s.tools[1].secs, None);
        assert_eq!(
            s.format_line("interrupted"),
            "turn timing (interrupted): brain codex-cli/gpt-5-mini effort low, voice zonos3-mini; \
             stt 0.42s, sent 1.05s, spawn 1.40s, first token 3.10s, \
             tools [speak 0.80s at 3.20s, list_voices - at 4.10s], first sentence 3.60s, \
             first audio 4.30s (tts 0.65s), end 7.90s; requests 2, tools 2"
        );
    }

    #[test]
    fn an_empty_timeline_prints_dashes() {
        let s = TurnTimeline::new(Instant::now()).summary();
        assert_eq!(
            s.format_line("complete"),
            "turn timing (complete): brain -, voice -; stt -, sent -, request -, first token -, \
             tools [], first sentence -, first audio - (tts -), end -; requests 0, tools 0"
        );
    }

    #[tokio::test]
    async fn the_task_local_reaches_the_turn_only() {
        let tl = TurnTimeline::new(Instant::now());
        mark(|t| t.request(Instant::now())); // outside: nothing
        scope(tl.clone(), async {
            mark(|t| t.request(Instant::now()));
        })
        .await;
        assert_eq!(tl.summary().requests, 1);
    }
}
